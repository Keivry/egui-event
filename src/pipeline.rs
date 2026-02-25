use crate::{Event, Flow, Process};

/// Internal result of running a pipeline, preserving the distinction between
/// a stage returning [`Flow::Break`] and a pipeline that ran to completion.
enum RunResult {
    /// All stages returned `Continue`; this is the final event.
    Completed(Box<dyn Event>),
    /// A stage returned `Break`; the event should be emitted as a production
    /// and propagated upward through any enclosing pipelines.
    Broken(Box<dyn Event>),
    /// A stage returned `Drop`; no production.
    Dropped,
}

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
/// `Pipeline` itself implements [`Process`], so pipelines can be nested.
#[derive(Default, Debug)]
pub struct Pipeline {
    stages: Vec<Box<dyn Process>>,
}

impl Pipeline {
    pub fn new() -> Self { Self::default() }

    /// Append a processing stage.
    pub fn add_stage(&mut self, stage: Box<dyn Process>) { self.stages.push(stage); }

    /// Remove and return the stage at `index`, or `None` if out of range.
    pub fn remove_stage(&mut self, index: usize) -> Option<Box<dyn Process>> {
        if index < self.stages.len() {
            Some(self.stages.remove(index))
        } else {
            None
        }
    }

    /// Remove all stages.
    pub fn clear_stages(&mut self) { self.stages.clear(); }

    /// Returns the number of stages in this pipeline.
    pub fn stage_count(&self) -> usize { self.stages.len() }

    /// Run the pipeline to completion, returning the final event or `None` if
    /// it was dropped by a stage.
    ///
    /// Note: both a normal completion and a [`Flow::Break`] return `Some`.  Use
    /// this method when you only need the produced event and do not care whether
    /// a stage broke early.
    #[must_use]
    pub fn run(&self, source: Box<dyn Event>) -> Option<Box<dyn Event>> {
        match self.run_inner(source) {
            RunResult::Completed(ev) | RunResult::Broken(ev) => Some(ev),
            RunResult::Dropped => None,
        }
    }

    fn run_inner(&self, source: Box<dyn Event>) -> RunResult {
        let mut current = source;
        for stage in &self.stages {
            match stage.process(current) {
                Flow::Continue(next) => current = next,
                Flow::Break(final_ev) => return RunResult::Broken(final_ev),
                Flow::Drop => return RunResult::Dropped,
            }
        }
        RunResult::Completed(current)
    }
}

impl Process for Pipeline {
    /// When used as a nested stage, [`Flow::Break`] from an inner stage propagates
    /// outward as [`Flow::Break`] so the enclosing pipeline also stops immediately.
    fn process(&self, source: Box<dyn Event>) -> Flow {
        match self.run_inner(source) {
            RunResult::Completed(ev) => Flow::Continue(ev),
            RunResult::Broken(ev) => Flow::Break(ev),
            RunResult::Dropped => Flow::Drop,
        }
    }
}
