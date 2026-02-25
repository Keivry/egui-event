use crate::{data::DataType, Event, EventId, EventPayload};

/// A general-purpose [`Event`] implementation backed by [`DataType`].
///
/// Useful for quick prototyping and simple egui interactions where defining a
/// dedicated struct is unnecessary.
///
/// # Example
/// ```rust
/// use egui_event::{basic_event::BasicEvent, Event};
///
/// let ev = BasicEvent::new(42, 100_i32);
/// assert_eq!(ev.id(), 42);
/// assert_eq!(ev.data().as_i32(), Some(100));
/// ```
#[derive(Clone, Debug)]
pub struct BasicEvent {
    id: EventId,
    data: DataType,
}

impl BasicEvent {
    /// Create a new event with `id` and a payload convertible into [`DataType`].
    pub fn new<T: Into<DataType>>(id: EventId, data: T) -> Self {
        Self {
            id,
            data: data.into(),
        }
    }

    /// Access the raw payload without going through the trait object.
    pub fn payload(&self) -> &DataType { &self.data }
}

impl Event for BasicEvent {
    fn id(&self) -> EventId { self.id }

    /// Returns a reference to the payload — no allocation, no clone.
    fn data(&self) -> &dyn EventPayload { &self.data }
}
