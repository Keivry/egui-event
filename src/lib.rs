mod dispatcher;
mod events;
mod reader;
mod registry;
mod signal;
mod signals;

pub use {
    dispatcher::{Dispatcher, HandlerId},
    events::Events,
    reader::{EventCursor, EventReader},
    registry::EventRegistry,
    signal::{ObserverId, Signal},
    signals::Signals,
};

/// Marker trait for event types.
pub trait Event: Send + Sync + 'static {}

// Re-export derive macro when "macros" feature is enabled
#[cfg(feature = "macros")]
pub use egui_event_macros::{Event, EventSet};
