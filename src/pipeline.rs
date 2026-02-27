use crate::{Event, Flow, Process};

/// Opaque identifier returned by [`Pipeline::add_stage`].
///
/// Pass this to [`Pipeline::remove_stage`] to remove a specific stage by identity
/// rather than by position index.
///
/// `StageId` values are unique within a single [`Pipeline`] instance but are
/// **not** globally unique across different pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageId(u64);

/// A sequential chain of [`Process`] stages.
///
/// Events flow through stages in insertion order.  Each stage returns a
/// [`Flow`] that controls whether processing continues:
///
/// * [`Flow::Continue`] — pass the (possibly transformed) event to the next stage.
/// * [`Flow::Break`] — stop early and emit the event as a production. When this pipeline is used as
///   a nested stage inside another pipeline, `Break` propagates outward as [`Flow::Break`] so the
///   outer pipeline also stops immediately.
/// * [`Flow::Drop`] — discard the event; no production is emitted.
///
/// # Empty pipeline behaviour
///
/// A pipeline with no stages is a **pass-through**: [`run`](Pipeline::run) returns
/// `Flow::Continue(source)` unchanged.  When registered with a [`Dispatcher`](crate::Dispatcher),
/// this means every emitted event for that ID will appear in productions.
/// If this is unintentional, check [`is_empty`](Pipeline::is_empty) before registering.
///
/// `Pipeline` itself implements [`Process`], so pipelines can be nested.
#[derive(Default)]
pub struct Pipeline {
    stages: Vec<(StageId, Box<dyn Process>)>,
    next_id: u64,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline")
            .field("stage_count", &self.stages.len())
            .finish_non_exhaustive()
    }
}

impl Pipeline {
    #[must_use]
    pub fn new() -> Self { Self::default() }

    /// Create a pipeline with pre-allocated capacity for `capacity` stages.
    ///
    /// Equivalent to [`Self::new`] but avoids repeated reallocations when
    /// the number of stages is known upfront.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            stages: Vec::with_capacity(capacity),
            next_id: 0,
        }
    }

    /// Append a processing stage and return its [`StageId`].
    ///
    /// The returned [`StageId`] can be used with [`Self::remove_stage`] to
    /// remove this exact stage later, regardless of how the stage list has
    /// been modified in the meantime.
    pub fn add_stage(&mut self, stage: Box<dyn Process>) -> StageId {
        let id = StageId(self.next_id);
        self.next_id += 1;
        self.stages.push((id, stage));
        id
    }

    /// Remove the stage identified by `id`, returning it on success.
    ///
    /// Returns `None` if no stage with the given `id` exists (e.g. already
    /// removed, or `id` from a different pipeline).
    #[must_use]
    pub fn remove_stage(&mut self, id: StageId) -> Option<Box<dyn Process>> {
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
    /// An empty pipeline acts as a pass-through: every event it receives is
    /// emitted unchanged as a [`Flow::Continue`] production.
    #[must_use]
    pub fn is_empty(&self) -> bool { self.stages.is_empty() }

    /// Run the pipeline, returning the [`Flow`] produced by the last deciding stage.
    ///
    /// * [`Flow::Continue`] — all stages passed the event through; the inner event is the final
    ///   production.
    /// * [`Flow::Break`]    — a stage stopped the pipeline early; the inner event is the
    ///   production.
    /// * [`Flow::Drop`]     — a stage discarded the event; no production.
    ///
    /// Both `Continue` and `Break` carry a production.  Callers that only need the
    /// event and do not care which variant fired can match both arms together:
    ///
    /// ```rust
    /// use egui_event::{basic_event::BasicEvent, fn_process::FnProcess, Flow, Pipeline};
    ///
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    ///
    /// match p.run(Box::new(BasicEvent::new(1, 0_i32))) {
    ///     Flow::Continue(ev) | Flow::Break(ev) => { /* use ev */ }
    ///     Flow::Drop => {}
    /// }
    /// ```
    #[must_use]
    pub fn run(&self, source: Box<dyn Event>) -> Flow {
        let mut current = source;
        for (_, stage) in &self.stages {
            match stage.process(current) {
                Flow::Continue(next) => current = next,
                Flow::Break(ev) => return Flow::Break(ev),
                Flow::Drop => return Flow::Drop,
            }
        }
        Flow::Continue(current)
    }
}

impl Process for Pipeline {
    /// When used as a nested stage, the inner pipeline's result propagates
    /// outward unchanged: `Continue` passes the event on, `Break` stops the
    /// enclosing pipeline immediately, `Drop` discards the event.
    fn process(&self, source: Box<dyn Event>) -> Flow { self.run(source) }
}
