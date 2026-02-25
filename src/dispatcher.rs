use {
    crate::{pipeline::Pipeline, Event, EventId},
    std::{
        collections::HashMap,
        sync::{
            mpsc::{self, Receiver, Sender},
            Arc,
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
/// # Async dispatch caveats
///
/// The thread pool has a fixed number of workers (default: `rayon`'s global
/// pool size, i.e. `available_parallelism - 1`).  Use
/// [`Dispatcher::with_pool_size`] to tune the pool for your workload.
///
/// If a pipeline stage panics on a worker thread the panic is caught by rayon
/// and the production is silently discarded.
///
    /// Pipelines registered with [`Self::register`] are shared via [`Arc`] so they can
/// be sent to worker threads without being moved out of the dispatcher.
pub struct Dispatcher {
    pipelines: HashMap<EventId, Arc<Pipeline>>,

    /// Pending events waiting for synchronous processing.
    pending: std::collections::VecDeque<Box<dyn Event>>,

    /// Results produced by synchronous `run()`.
    productions: Vec<Box<dyn Event>>,

    /// Sender cloned into every worker thread.
    async_tx: Sender<Box<dyn Event>>,
    /// Receiver polled on the calling thread.
    async_rx: Receiver<Box<dyn Event>>,

    /// Rayon thread pool for async dispatch.
    pool: rayon::ThreadPool,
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
    pub fn try_with_pool_size(
        pool_size: usize,
    ) -> Result<Self, rayon::ThreadPoolBuildError> {
        let (tx, rx) = mpsc::channel();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(pool_size)
            .build()?;
        Ok(Self {
            pipelines: HashMap::new(),
            pending: std::collections::VecDeque::new(),
            productions: Vec::new(),
            async_tx: tx,
            async_rx: rx,
            pool,
        })
    }

    // ── Pipeline registration ─────────────────────────────────────────────

    /// Register a pipeline for `event_id`.  Overwrites any existing pipeline.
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
    /// catches the panic) and the production is silently discarded.
    ///
    /// # No-pipeline behaviour
    /// If no pipeline is registered for the event ID the event is dropped.  In
    /// debug builds a warning is printed to `stderr`.
    pub fn emit_async(&mut self, event: Box<dyn Event>) {
        if let Some(pipeline) = self.pipelines.get(&event.id()).cloned() {
            let tx = self.async_tx.clone();
            self.pool.spawn(move || {
                if let Some(product) = pipeline.run(event) {
                    let _ = tx.send(product);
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
            let pipeline = Arc::clone(pipeline);
            if let Some(product) = pipeline.run(event) {
                self.productions.push(product);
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
    pub fn poll_productions(&mut self) {
        while let Ok(product) = self.async_rx.try_recv() {
            self.productions.push(product);
        }
    }

    // ── Consuming productions ─────────────────────────────────────────────

    /// Take all productions (both sync and async), leaving the buffer empty.
    ///
    /// Typical egui usage:
    /// ```rust
    /// use egui_event::{basic_event::BasicEvent, fn_process::FnProcess, Dispatcher, Flow, Pipeline};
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
