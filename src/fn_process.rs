use crate::{Event, Flow, Process};

/// Adapt a closure into a [`Process`] stage.
///
/// This avoids boilerplate struct definitions for simple transformations.
///
/// # Example
/// ```rust
/// use egui_event::{Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
///
/// let mut pipeline = Pipeline::new();
/// pipeline.add_stage(Box::new(FnProcess::new(|ev| {
///     // pass through unchanged
///     Flow::Continue(ev)
/// })));
/// ```
pub struct FnProcess<F>(F);

impl<F> std::fmt::Debug for FnProcess<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FnProcess").field(&"<closure>").finish()
    }
}

impl<F> FnProcess<F>
where
    F: Fn(Box<dyn Event>) -> Flow + Send + Sync + 'static,
{
    /// Wrap a closure as a [`Process`] stage.
    ///
    /// The closure receives ownership of the event and must return a [`Flow`]
    /// indicating how the pipeline should proceed.
    pub fn new(f: F) -> Self { FnProcess(f) }
}

impl<F> Process for FnProcess<F>
where
    F: Fn(Box<dyn Event>) -> Flow + Send + Sync + 'static,
{
    fn process(&self, source: Box<dyn Event>) -> Flow { (self.0)(source) }
}
