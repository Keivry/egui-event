use crate::{Event, EventId, EventPayload, data::Payload};

/// A general-purpose [`Event`] implementation backed by [`Payload`].
///
/// Useful for quick prototyping and simple egui interactions where defining a
/// dedicated struct is unnecessary.
///
/// # Example
/// ```rust
/// use egui_event::{Event, basic_event::BasicEvent, try_extract};
///
/// let ev = BasicEvent::new(42, 100_i32);
/// assert_eq!(ev.id(), 42);
/// assert_eq!(try_extract!(ev.data(), i32).copied(), Some(100));
/// ```
#[derive(Clone, Debug)]
pub struct BasicEvent {
    id: EventId,
    data: Payload,
}

impl BasicEvent {
    /// Create a new event with `id` and a payload convertible into [`Payload`].
    pub fn new<T: Into<Payload>>(id: EventId, data: T) -> Self {
        Self {
            id,
            data: data.into(),
        }
    }

    /// Access the raw payload without going through the trait object.
    #[must_use]
    pub fn payload(&self) -> &Payload { &self.data }
}

impl Event for BasicEvent {
    fn id(&self) -> EventId { self.id }

    /// Returns a reference to the payload — no allocation, no clone.
    fn data(&self) -> &dyn EventPayload { &self.data }
}
