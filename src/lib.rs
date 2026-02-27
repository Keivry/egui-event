mod data;
mod dispatcher;
mod event_queue;
mod pipeline;

pub mod app_dispatcher;
pub mod app_process;
pub mod basic_event;
pub mod fn_process;

pub use {
    app_dispatcher::AppDispatcher,
    app_process::{AppPipeline, AppProcess, AppStageId, FnAppProcess},
    data::Payload,
    dispatcher::Dispatcher,
    pipeline::{Pipeline, StageId},
};

pub type EventId = u64;

/// Controls how data flows through a [`Pipeline`].
///
/// # Design note: `Clone` not implemented
///
/// `Flow` wraps a `Box<dyn Event>` trait object.  Because `Box<dyn Event>`
/// cannot be cloned without adding a `dyn-clone` dependency or a `clone_box`
/// method to the `Event` trait, `Flow` intentionally does **not** implement
/// `Clone`.  To reuse an event in multiple stages, re-emit it explicitly or
/// use `Arc<dyn Event>` in your application layer.
pub enum Flow {
    /// Pass the event to the next stage.
    ///
    /// # Pass-through (zero allocation)
    ///
    /// When a stage does not need to transform the event, move the incoming
    /// `source` directly into `Continue` — no heap allocation occurs:
    ///
    /// ```rust
    /// use egui_event::{Flow, Pipeline, fn_process::FnProcess};
    ///
    /// let mut p = Pipeline::new();
    /// // Zero-allocation pass-through: reuses the existing Box<dyn Event>.
    /// p.add_stage(Box::new(FnProcess::new(|source| Flow::Continue(source))));
    /// ```
    ///
    /// # Transform (allocates a new event)
    ///
    /// When a stage needs to produce a *different* event, construct and box it:
    ///
    /// ```rust
    /// use egui_event::{Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
    ///
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| {
    ///     // Reads the current value, then allocates a new event with the result.
    ///     let val = egui_event::try_extract!(ev.data(), i32)
    ///         .copied()
    ///         .unwrap_or(0);
    ///     Flow::Continue(Box::new(BasicEvent::new(ev.id(), val + 1)))
    /// })));
    /// ```
    Continue(Box<dyn Event>),
    /// Stop the pipeline and emit the event as a production.
    ///
    /// When a [`Pipeline`] is used as a nested stage, `Break` propagates
    /// outward so the enclosing pipeline also stops immediately.
    Break(Box<dyn Event>),
    /// Discard the event; no production is emitted.
    Drop,
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Flow::Continue(_) => write!(f, "Flow::Continue(<event>)"),
            Flow::Break(_) => write!(f, "Flow::Break(<event>)"),
            Flow::Drop => write!(f, "Flow::Drop"),
        }
    }
}

// ── Sealed trait machinery ────────────────────────────────────────────────────
//
// `EventPayload` is sealed: only types within this crate (and types that
// explicitly implement the private `Sealed` marker) can implement it.
// This prevents downstream crates from accidentally providing an incomplete
// implementation (e.g. only `as_any`) and silently returning `None` from all
// the other accessors.
#[doc(hidden)]
pub mod private {
    pub trait Sealed {}
}

/// Read-only typed accessor for an event payload.
///
/// ## Preferred access: `try_extract!`
///
/// Use the [`try_extract!`] macro as the **primary** way to read a payload.
/// It works uniformly for all variants — primitives, strings, `Composite`, and
/// `Custom` — by delegating to [`as_any`](EventPayload::as_any):
///
/// ```rust
/// use egui_event::{Event, basic_event::BasicEvent, try_extract};
///
/// let ev = BasicEvent::new(1, 42_i32);
/// if let Some(n) = try_extract!(ev.data(), i32) {
///     println!("got i32: {}", n);
/// }
/// ```
///
/// ## `as_any` for downcasting
///
/// [`as_any`](EventPayload::as_any) enables direct downcasting:
///
/// ```rust
/// use egui_event::{Event, basic_event::BasicEvent};
///
/// let ev = BasicEvent::new(1, "hello");
/// let s = ev.data().as_any().downcast_ref::<String>();
/// ```
///
/// ## Sealed trait
///
/// This trait is **sealed**: you cannot implement it outside this crate.
/// Use [`Payload`] as the payload type for `BasicEvent`, or derive [`Event`]
/// with `#[derive(Event)]` for your own types (the macro generates the impl).
pub trait EventPayload: Send + Sync + private::Sealed {
    /// Returns a reference to the inner value for downcasting via [`try_extract!`].
    ///
    /// Each variant exposes its inner value for downcasting via [`try_extract!`]:
    /// primitives return a reference to the primitive, `Str` returns `&String`,
    /// `Composite` returns `&Vec<Payload>`, `None` returns `&()`, and `Custom`
    /// returns a reference to the wrapped user type (not the `Arc` itself).
    fn as_any(&self) -> &dyn std::any::Any;

    /// Returns `true` if this payload carries no data ([`Payload::None`]).
    fn is_none(&self) -> bool { false }

    /// Access the elements of a [`Payload::Composite`] payload as a slice.
    /// Only [`Payload::Composite`] returns `Some`; all other variants return `None`.
    fn as_slice(&self) -> Option<&[Payload]> { None }
}

/// A dispatchable event carrying an ID and a payload.
///
/// Implementations must be `Send + Sync` so that events can be moved into
/// background threads by the [`Dispatcher`].
///
/// `data()` returns a reference — zero allocation, no clone.
pub trait Event: Send + Sync + 'static {
    fn id(&self) -> EventId;

    /// Borrow the event's payload.  No heap allocation.
    fn data(&self) -> &dyn EventPayload;
}

/// A single processing stage in a [`Pipeline`].
///
/// Must be `Send + Sync` so stages can be shared across threads.
pub trait Process: Send + Sync {
    #[must_use]
    fn process(&self, source: Box<dyn Event>) -> Flow;
}

/// Extract a typed payload reference from an [`EventPayload`].
///
/// This is the **preferred** way to read any event payload.  It works
/// uniformly for all [`Payload`] variants — primitives, strings, `Composite`,
/// and `Custom` types — by delegating to [`EventPayload::as_any`].
///
/// Returns `Option<&T>`.  For string payloads use `str` as the type to get
/// `Option<&str>` directly without a `String` intermediate.
///
/// # Examples
///
/// ```rust
/// use egui_event::{Event, basic_event::BasicEvent, try_extract};
///
/// // Primitive payload
/// let ev = BasicEvent::new(1, 42_i32);
/// assert_eq!(try_extract!(ev.data(), i32), Some(&42_i32));
///
/// // Wrong type returns None — no panic
/// assert_eq!(try_extract!(ev.data(), bool), None);
///
/// // String payload — use `str` to get &str directly
/// let ev = BasicEvent::new(2, "hello");
/// assert_eq!(try_extract!(ev.data(), str), Some("hello"));
/// ```
///
/// # Custom payloads
///
/// ```rust
/// use egui_event::{Payload, Event, basic_event::BasicEvent, try_extract};
///
/// #[derive(Clone, PartialEq, Debug)]
/// struct Config {
///     debug: bool,
/// }
///
/// let ev = BasicEvent::new(1, Payload::custom(Config { debug: true }));
/// let cfg = try_extract!(ev.data(), Config).unwrap();
/// assert!(cfg.debug);
/// ```
#[macro_export]
macro_rules! try_extract {
    ($data:expr, str) => {
        $data.as_any().downcast_ref::<String>().map(|s| s.as_str())
    };
    ($data:expr, $type:ty) => {
        $data.as_any().downcast_ref::<$type>()
    };
}

/// Extract a human-readable message from a caught panic payload.
///
/// Used internally by [`Dispatcher`] and [`AppDispatcher`] to format panic
/// diagnostics in `catch_unwind` handlers.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-string panic payload>")
}

/// Construct a [`Payload`] from zero to four values.
///
/// This is a convenience macro for the most common `Payload` construction
/// patterns, avoiding verbose `Payload::from(...)` calls.
///
/// # Forms
///
/// | Invocation | Equivalent |
/// |---|---|
/// | `payload!()` | `Payload::None` |
/// | `payload!(val)` | `Payload::from(val)` |
/// | `payload!(a, b)` | `Payload::from((a, b))` |
/// | `payload!(a, b, c)` | `Payload::from((a, b, c))` |
/// | `payload!(a, b, c, d)` | `Payload::from((a, b, c, d))` |
///
/// # Examples
///
/// ```rust
/// use egui_event::{Payload, payload};
///
/// // Empty
/// assert!(matches!(payload!(), Payload::None));
///
/// // Single value — matches the i32 variant
/// assert!(matches!(payload!(42_i32), Payload::I32(42)));
///
/// // Pair
/// let p = payload!(1_i32, 2_i64);
/// let (a, b) = p.as_pair::<i32, i64>().unwrap();
/// assert_eq!((*a, *b), (1, 2));
///
/// // Trailing comma is allowed
/// let p = payload!(10_i32, 20_i32,);
/// assert!(p.as_pair::<i32, i32>().is_some());
/// ```
#[macro_export]
macro_rules! payload {
    () => {
        $crate::Payload::None
    };
    ($val:expr $(,)?) => {
        $crate::Payload::from($val)
    };
    ($a:expr, $b:expr $(,)?) => {
        $crate::Payload::from(($a, $b))
    };
    ($a:expr, $b:expr, $c:expr $(,)?) => {
        $crate::Payload::from(($a, $b, $c))
    };
    ($a:expr, $b:expr, $c:expr, $d:expr $(,)?) => {
        $crate::Payload::from(($a, $b, $c, $d))
    };
}
