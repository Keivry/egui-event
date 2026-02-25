mod data;
mod dispatcher;
mod pipeline;

pub mod basic_event;
pub mod fn_process;

pub use {data::DataType, dispatcher::Dispatcher, pipeline::Pipeline};

pub type EventId = u64;

/// Controls how data flows through a [`Pipeline`].
#[non_exhaustive]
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
/// It works uniformly for all variants — primitives, strings, `Complex`, and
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
/// ## Deprecated typed accessors
///
/// The individual `as_bool()`, `as_i32()`, `as_str()`, `as_i32_at()` … methods
/// are **deprecated** and will be removed in a future release.  They exist only
/// for backwards compatibility.  Migrate to [`try_extract!`] instead.
///
/// ## Sealed trait
///
/// This trait is **sealed**: you cannot implement it outside this crate.
/// Use [`DataType`] as the payload type for `BasicEvent`, or derive [`Event`]
/// with `#[derive(Event)]` for your own types (the macro generates the impl).
pub trait EventPayload: Send + Sync + private::Sealed {
    /// Returns a reference to the inner value for downcasting via [`try_extract!`].
    ///
    /// Each variant exposes its inner primitive (or `Arc` payload for `Custom`,
    /// `Vec<DataType>` for `Complex`, `&()` for `None`) so that
    /// `downcast_ref::<T>()` works correctly.
    fn as_any(&self) -> &dyn std::any::Any;

    /// Returns `true` if this payload carries no data ([`DataType::None`]).
    fn is_none(&self) -> bool { false }

    /// Returns the boolean value, or `None` if the payload is not [`DataType::Bool`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, bool)` instead")]
    fn as_bool(&self) -> Option<bool> { None }
    /// Returns the `i8` value, or `None` if the payload is not [`DataType::I8`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, i8)` instead")]
    fn as_i8(&self) -> Option<i8> { None }
    /// Returns the `i16` value, or `None` if the payload is not [`DataType::I16`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, i16)` instead")]
    fn as_i16(&self) -> Option<i16> { None }
    /// Returns the `i32` value, or `None` if the payload is not [`DataType::I32`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, i32)` instead")]
    fn as_i32(&self) -> Option<i32> { None }
    /// Returns the `i64` value, or `None` if the payload is not [`DataType::I64`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, i64)` instead")]
    fn as_i64(&self) -> Option<i64> { None }
    /// Returns the `u32` value, or `None` if the payload is not [`DataType::U32`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, u32)` instead")]
    fn as_u32(&self) -> Option<u32> { None }
    /// Returns the `u64` value, or `None` if the payload is not [`DataType::U64`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, u64)` instead")]
    fn as_u64(&self) -> Option<u64> { None }
    /// Returns the `usize` value, or `None` if the payload is not [`DataType::Usize`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, usize)` instead")]
    fn as_usize(&self) -> Option<usize> { None }
    /// Returns the `f32` value, or `None` if the payload is not [`DataType::F32`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, f32)` instead")]
    fn as_f32(&self) -> Option<f32> { None }
    /// Returns the `f64` value, or `None` if the payload is not [`DataType::F64`].
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, f64)` instead")]
    fn as_f64(&self) -> Option<f64> { None }

    /// Borrow the string payload.  Returns `None` if the payload is not a string.
    #[deprecated(
        since = "0.2.0",
        note = "use `try_extract!(data, String)` or `try_extract!(data, str)` instead"
    )]
    fn as_str(&self) -> Option<&str> { None }

    /// Clone and return the string payload.  Prefer [`as_str`](Self::as_str) to avoid allocating.
    #[deprecated(since = "0.2.0", note = "use `try_extract!(data, String)` instead")]
    fn as_string(&self) -> Option<String> {
        #[allow(deprecated)]
        self.as_str().map(|s| s.to_string())
    }

    /// Returns the boolean at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_slice()` and `try_extract!` on individual elements"
    )]
    fn as_bool_at(&self, _idx: usize) -> Option<bool> { None }
    /// Returns the `i8` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_slice()` and `try_extract!` on individual elements"
    )]
    fn as_i8_at(&self, _idx: usize) -> Option<i8> { None }
    /// Returns the `i16` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_slice()` and `try_extract!` on individual elements"
    )]
    fn as_i16_at(&self, _idx: usize) -> Option<i16> { None }
    /// Returns the `i32` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_i32_at(&self, _idx: usize) -> Option<i32> { None }
    /// Returns the `i64` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_i64_at(&self, _idx: usize) -> Option<i64> { None }
    /// Returns the `u32` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_u32_at(&self, _idx: usize) -> Option<u32> { None }
    /// Returns the `u64` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_u64_at(&self, _idx: usize) -> Option<u64> { None }
    /// Returns the `usize` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_usize_at(&self, _idx: usize) -> Option<usize> { None }
    /// Returns the `f32` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_f32_at(&self, _idx: usize) -> Option<f32> { None }
    /// Returns the `f64` at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_f64_at(&self, _idx: usize) -> Option<f64> { None }
    /// Borrow the string at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_str_at(&self, _idx: usize) -> Option<&str> { None }

    /// Clone and return the string at `idx` inside a [`DataType::Complex`] payload.
    #[deprecated(
        since = "0.2.0",
        note = "use `data.as_pair()`, `data.as_triple()`, or `data.as_slice()` instead"
    )]
    fn as_string_at(&self, idx: usize) -> Option<String> {
        #[allow(deprecated)]
        self.as_str_at(idx).map(|s| s.to_string())
    }

    /// Access the elements of a [`DataType::Complex`] payload as a slice.
    /// Only [`DataType::Complex`] returns `Some`; all other variants return `None`.
    fn as_slice(&self) -> Option<&[DataType]> { None }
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
/// Implementing `Debug` is required to allow `Pipeline` and `Dispatcher`
/// to be debuggable.
pub trait Process: Send + Sync + std::fmt::Debug {
    fn process(&self, source: Box<dyn Event>) -> Flow;
}

/// Extract a typed payload reference from an [`EventPayload`].
///
/// This is the **preferred** way to read any event payload.  It works
/// uniformly for all [`DataType`] variants — primitives, strings, `Complex`,
/// and `Custom` types — by delegating to [`EventPayload::as_any`].
///
/// Returns `Option<&T>`.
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
/// ```
///
/// # Custom payloads
///
/// ```rust
/// use egui_event::{DataType, Event, basic_event::BasicEvent, try_extract};
///
/// #[derive(Clone, PartialEq, Debug)]
/// struct Config {
///     debug: bool,
/// }
///
/// let ev = BasicEvent::new(1, DataType::custom(Config { debug: true }));
/// let cfg = try_extract!(ev.data(), Config).unwrap();
/// assert!(cfg.debug);
/// ```
#[macro_export]
macro_rules! try_extract {
    ($data:expr, $type:ty) => {
        $data.as_any().downcast_ref::<$type>()
    };
}
