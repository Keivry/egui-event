// SPDX-License-Identifier: MIT OR Apache-2.0

//! Type-safe, double-buffered event system for [egui](https://github.com/emilk/egui) applications.
//!
//! Inspired by [Bevy](https://bevyengine.org/)'s `Events<T>` / `EventReader<T>`.
//! Decouples UI interactions from business logic with **compile-time type safety** —
//! no runtime downcasting, no `dyn Event`, no `Box<dyn Any>`.
//!
//! # Core types
//!
//! | Type | Role |
//! |---|---|
//! | [`Events<E>`] | Double-buffered storage for one event type |
//! | [`EventReader<E>`] | Cursor-based reader; each instance tracks its own position |
//! | [`EventRegistry`] | Central registry owning one `Events<E>` per type |
//! | [`Dispatcher<S>`] | Routes events to registered handlers with `&mut S` state access |
//! | [`Signal<E>`] | Immediate (non-buffered) single-type observer hub |
//! | [`Signals<S>`] | Immediate multi-type observer hub with shared state |
//!
//! # Quick start
//!
//! ```rust
//! use egui_event::{Event, EventReader, EventRegistry};
//!
//! struct ButtonClicked(String);
//! impl Event for ButtonClicked {}
//!
//! let mut registry = EventRegistry::new();
//! let mut reader = EventReader::<ButtonClicked>::new();
//!
//! registry.send(ButtonClicked("go".to_string()));
//!
//! for ev in reader.read(registry.events::<ButtonClicked>()) {
//!     println!("clicked: {}", ev.0);
//! }
//!
//! registry.update(); // rotate double buffers once per frame
//! ```
//!
//! # Feature flags
//!
//! | Feature | Default | Description |
//! |---|---|---|
//! | `macros` | off | Enables `#[derive(Event)]` and `#[derive(EventSet)]` |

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
