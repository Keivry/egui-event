//! App-aware processing stages for use in the egui main thread.
//!
//! [`AppProcess<App>`] is a companion to [`Process`](crate::Process) that adds
//! mutable access to application state.  Unlike [`Process`], it does **not**
//! require `Send + Sync` — stages run on the egui main thread only and may
//! freely mutate `App`.
//!
//! # When to use this instead of [`Process`]
//!
//! | Trait | Use when |
//! |---|---|
//! | [`Process`](crate::Process) | Pure data transformation; no app state needed |
//! | [`AppProcess<App>`] | Stage needs to call app methods / mutate app state |
//!
//! # Architecture
//!
//! ```text
//! egui-event Dispatcher          egui main-thread pipeline
//! ─────────────────────          ──────────────────────────
//! emit → Pipeline (pure)  →  productions  →  AppPipeline<App>
//!   (Process stages)               │              │
//!   Send + Sync ✓           consumed each     &mut App
//!                               frame            │
//!                                           AppProcess stages
//! ```
//!
//! # Example
//!
//! ```rust
//! use egui_event::{
//!     Flow,
//!     app_process::{AppPipeline, FnAppProcess},
//!     basic_event::BasicEvent,
//! };
//!
//! #[derive(Debug, Default)]
//! struct MyApp {
//!     counter: i32,
//! }
//!
//! const INC_EVENT: u64 = 1;
//!
//! let mut pipeline: AppPipeline<MyApp> = AppPipeline::new();
//!
//! pipeline.add_stage(Box::new(FnAppProcess::new(|app: &mut MyApp, ev| {
//!     app.counter += 1;
//!     Flow::Continue(ev)
//! })));
//!
//! let mut app = MyApp::default();
//! pipeline.run(&mut app, Box::new(BasicEvent::new(INC_EVENT, 0_i32)));
//! assert_eq!(app.counter, 1);
//! ```

use {
    crate::{Event, Flow},
    std::fmt::Debug,
};

// ── StageId ───────────────────────────────────────────────────────────────────

/// Opaque identifier returned by [`AppPipeline::add_stage`].
///
/// Pass this to [`AppPipeline::remove_stage`] to remove a specific stage by
/// identity rather than by position index.
///
/// `AppStageId` values are unique within a single [`AppPipeline`] instance but
/// are **not** globally unique across different pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AppStageId(u64);

// ── Core trait ────────────────────────────────────────────────────────────────

/// A processing stage with mutable access to application state.
///
/// Implement this trait when a pipeline stage needs to call methods on your
/// `App` type.  For pure data-transformation stages, prefer implementing
/// [`Process`](crate::Process) instead.
///
/// ## No `Send + Sync` requirement
///
/// `AppProcess<App>` runs exclusively on the egui main thread.  If your `App`
/// is not `Send + Sync`, you can still implement this trait freely.
///
/// ## Example — named struct
///
/// ```rust
/// use egui_event::{Event, Flow, app_process::AppProcess};
///
/// #[derive(Debug, Default)]
/// struct Counter {
///     count: u32,
/// }
///
/// #[derive(Debug)]
/// struct IncrementStage;
///
/// impl AppProcess<Counter> for IncrementStage {
///     fn process(&self, app: &mut Counter, source: Box<dyn Event>) -> Flow {
///         app.count += 1;
///         Flow::Continue(source)
///     }
/// }
/// ```
pub trait AppProcess<App>: Debug {
    /// Run this stage.
    ///
    /// * `app`    — mutable reference to the application state.
    /// * `source` — the incoming event.
    ///
    /// Returns a [`Flow`] controlling whether the pipeline continues.
    fn process(&self, app: &mut App, source: Box<dyn Event>) -> Flow;
}

// ── Pipeline ──────────────────────────────────────────────────────────────────

/// A sequential chain of [`AppProcess`] stages.
///
/// Mirrors [`Pipeline`](crate::Pipeline) but passes `&mut App` through every
/// stage.  Pipelines can be nested: [`AppPipeline`] itself implements
/// [`AppProcess`].
///
/// # Flow semantics
///
/// Identical to [`Pipeline`](crate::Pipeline):
///
/// | Variant | Effect |
/// |---|---|
/// | `Continue(ev)` | Pass event to the next stage |
/// | `Break(ev)` | Stop early; `ev` is the production |
/// | `Drop` | Discard event; no production |
///
/// # Example
///
/// ```rust
/// use egui_event::{
///     Flow,
///     app_process::{AppPipeline, FnAppProcess},
///     basic_event::BasicEvent,
/// };
///
/// #[derive(Debug, Default)]
/// struct App {
///     log: Vec<String>,
/// }
///
/// let mut pipeline: AppPipeline<App> = AppPipeline::new();
/// pipeline.add_stage(Box::new(FnAppProcess::new(|app: &mut App, ev| {
///     app.log.push("stage1".into());
///     Flow::Continue(ev)
/// })));
/// pipeline.add_stage(Box::new(FnAppProcess::new(|app: &mut App, ev| {
///     app.log.push("stage2".into());
///     Flow::Continue(ev)
/// })));
///
/// let mut app = App::default();
/// pipeline.run(&mut app, Box::new(BasicEvent::new(1, 0_i32)));
/// assert_eq!(app.log, ["stage1", "stage2"]);
/// ```
#[derive(Debug)]
pub struct AppPipeline<App> {
    stages: Vec<(AppStageId, Box<dyn AppProcess<App>>)>,
    next_id: u64,
}

impl<App> Default for AppPipeline<App> {
    fn default() -> Self { Self { stages: Vec::new(), next_id: 0 } }
}

impl<App> AppPipeline<App> {
    /// Create an empty pipeline.
    #[must_use]
    pub fn new() -> Self { Self::default() }

    /// Create a pipeline with pre-allocated capacity for `capacity` stages.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            stages: Vec::with_capacity(capacity),
            next_id: 0,
        }
    }

    /// Append a stage to the end of the pipeline and return its [`AppStageId`].
    ///
    /// The returned [`AppStageId`] can be used with [`Self::remove_stage`] to
    /// remove this exact stage later.
    pub fn add_stage(&mut self, stage: Box<dyn AppProcess<App>>) -> AppStageId {
        let id = AppStageId(self.next_id);
        self.next_id += 1;
        self.stages.push((id, stage));
        id
    }

    /// Remove the stage identified by `id`, returning it on success.
    ///
    /// Returns `None` if no stage with the given `id` exists.
    #[must_use]
    pub fn remove_stage(&mut self, id: AppStageId) -> Option<Box<dyn AppProcess<App>>> {
        if let Some(pos) = self.stages.iter().position(|(sid, _)| *sid == id) {
            Some(self.stages.remove(pos).1)
        } else {
            None
        }
    }

    /// Remove all stages.
    pub fn clear_stages(&mut self) { self.stages.clear(); }

    /// Returns the number of stages in this pipeline.
    #[must_use]
    pub fn stage_count(&self) -> usize { self.stages.len() }

    /// Returns `true` if this pipeline has no stages.
    ///
    /// An empty pipeline acts as a pass-through.
    #[must_use]
    pub fn is_empty(&self) -> bool { self.stages.is_empty() }

    /// Run the pipeline, passing `app` through every stage.
    ///
    /// An empty pipeline returns `Flow::Continue(source)` unchanged.
    #[must_use]
    pub fn run(&self, app: &mut App, source: Box<dyn Event>) -> Flow {
        let mut current = source;
        for (_, stage) in &self.stages {
            match stage.process(app, current) {
                Flow::Continue(next) => current = next,
                Flow::Break(ev) => return Flow::Break(ev),
                Flow::Drop => return Flow::Drop,
            }
        }
        Flow::Continue(current)
    }
}

/// `AppPipeline` implements `AppProcess` so pipelines can be nested.
impl<App: Debug> AppProcess<App> for AppPipeline<App> {
    /// Delegates to [`AppPipeline::run`]; `Break` and `Drop` propagate outward.
    fn process(&self, app: &mut App, source: Box<dyn Event>) -> Flow { self.run(app, source) }
}

// ── Closure adapter ───────────────────────────────────────────────────────────

/// Adapt a closure into an [`AppProcess`] stage.
///
/// This avoids boilerplate struct definitions for simple one-off stages.
///
/// # Example
///
/// ```rust
/// use egui_event::{
///     Flow,
///     app_process::{AppPipeline, FnAppProcess},
///     basic_event::BasicEvent,
/// };
///
/// #[derive(Debug, Default)]
/// struct App {
///     value: i32,
/// }
///
/// let mut p: AppPipeline<App> = AppPipeline::new();
/// p.add_stage(Box::new(FnAppProcess::new(|app: &mut App, ev| {
///     app.value = 42;
///     Flow::Continue(ev)
/// })));
///
/// let mut app = App::default();
/// p.run(&mut app, Box::new(BasicEvent::new(1, 0_i32)));
/// assert_eq!(app.value, 42);
/// ```
pub struct FnAppProcess<App, F> {
    handler: F,
    _app: std::marker::PhantomData<fn(&mut App)>,
}

impl<App, F> Debug for FnAppProcess<App, F> {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.debug_tuple("FnAppProcess").field(&"<closure>").finish()
    }
}

impl<App, F> FnAppProcess<App, F>
where
    F: Fn(&mut App, Box<dyn Event>) -> Flow + 'static,
{
    /// Wrap a closure as an [`AppProcess`] stage.
    ///
    /// The closure receives `&mut App` and ownership of the event, and must
    /// return a [`Flow`] indicating how the pipeline should proceed.
    pub fn new(f: F) -> Self {
        Self {
            handler: f,
            _app: std::marker::PhantomData,
        }
    }
}

impl<App, F> AppProcess<App> for FnAppProcess<App, F>
where
    App: Debug,
    F: Fn(&mut App, Box<dyn Event>) -> Flow + 'static,
{
    fn process(&self, app: &mut App, source: Box<dyn Event>) -> Flow { (self.handler)(app, source) }
}
