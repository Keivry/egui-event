// SPDX-License-Identifier: MIT OR Apache-2.0

use {
    crate::{
        Event,
        events::{AnyEvents, Events},
    },
    ahash::AHashMap,
    std::{
        any::{TypeId, type_name},
        fmt,
    },
};

/// Centralized registry that owns one [`Events<E>`](crate::Events) storage per
/// event type.
///
/// Call [`update`](Self::update) once per frame to rotate the double buffers.
/// Events are retained for **2 update cycles** and permanently discarded
/// afterwards — readers that fall more than one cycle behind will silently miss
/// those events.
pub struct EventRegistry {
    storages: AHashMap<TypeId, Box<dyn AnyEvents>>,
}

impl Default for EventRegistry {
    fn default() -> Self { Self::new() }
}

impl fmt::Debug for EventRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventRegistry")
            .field("registered_types", &self.storages.len())
            .finish_non_exhaustive()
    }
}

impl EventRegistry {
    /// Creates a new, empty registry with no event types registered.
    pub fn new() -> Self {
        Self {
            storages: AHashMap::new(),
        }
    }

    /// Explicitly pre-registers event type `E` without sending any event.
    ///
    /// Optional — [`send`](Self::send) auto-registers on first use. Call this
    /// when you need [`events`](Self::events) to succeed before the first `send`.
    pub fn register_event<E: Event>(&mut self) {
        self.storages
            .entry(TypeId::of::<E>())
            .or_insert_with(|| Box::new(Events::<E>::new()));
    }

    /// Sends an event, auto-registering the type on first use.
    ///
    /// If event type `E` has not been registered yet, it is registered
    /// automatically before the event is stored. This means `send` never
    /// requires a prior [`register_event`](Self::register_event) call.
    ///
    /// Note: [`events`](Self::events) and [`events_mut`](Self::events_mut) will
    /// panic if called before `send` or `register_event` has been called for
    /// type `E`; use [`try_events`](Self::try_events) for a non-panicking
    /// variant when registration is not guaranteed.
    ///
    /// Uses a single [`Entry`](std::collections::hash_map::Entry) lookup
    /// instead of two separate map accesses.
    pub fn send<E: Event>(&mut self, event: E) {
        self.storages
            .entry(TypeId::of::<E>())
            .or_insert_with(|| Box::new(Events::<E>::new()))
            .as_any_mut()
            .downcast_mut::<Events<E>>()
            .expect("impossible: TypeId mismatch in EventRegistry")
            .send(event);
    }

    /// Returns a shared reference to the event storage for type `E`.
    ///
    /// # Panics
    ///
    /// Panics if event type `E` has not been registered (i.e. [`send`](Self::send)
    /// has never been called for `E` and [`register_event`](Self::register_event)
    /// has not been invoked). Use [`try_events`](Self::try_events) for a
    /// non-panicking variant.
    pub fn events<E: Event>(&self) -> &Events<E> {
        self.try_events()
            .unwrap_or_else(|| panic!("Event type '{}' not registered", type_name::<E>()))
    }

    /// Returns an exclusive reference to the event storage for type `E`.
    ///
    /// # Panics
    ///
    /// Panics if event type `E` has not been registered (i.e. [`send`](Self::send)
    /// has never been called for `E` and [`register_event`](Self::register_event)
    /// has not been invoked). Use [`try_events_mut`](Self::try_events_mut) for a
    /// non-panicking variant.
    pub fn events_mut<E: Event>(&mut self) -> &mut Events<E> {
        self.try_events_mut()
            .unwrap_or_else(|| panic!("Event type '{}' not registered", type_name::<E>()))
    }

    pub fn try_events<E: Event>(&self) -> Option<&Events<E>> { self.get_storage::<E>() }

    pub fn try_events_mut<E: Event>(&mut self) -> Option<&mut Events<E>> {
        self.get_storage_mut::<E>()
    }

    /// Rotates the double buffers for **all** registered event types.
    ///
    /// Call once per frame, typically at the start of `App::update`.
    pub fn update(&mut self) {
        for storage in self.storages.values_mut() {
            storage.update();
        }
    }

    /// Immediately discards all events of type `E` in both buffers.
    ///
    /// No-op if `E` is not registered.
    pub fn clear<E: Event>(&mut self) {
        if let Some(storage) = self.get_storage_mut::<E>() {
            storage.clear();
        }
    }

    /// Immediately discards all events across every registered type.
    pub fn clear_all(&mut self) {
        for storage in self.storages.values_mut() {
            storage.clear();
        }
    }

    /// Returns `true` if event type `E` has been registered (via [`send`](Self::send)
    /// or [`register_event`](Self::register_event)).
    pub fn contains<E: Event>(&self) -> bool { self.storages.contains_key(&TypeId::of::<E>()) }

    fn get_storage<E: Event>(&self) -> Option<&Events<E>> {
        self.storages
            .get(&TypeId::of::<E>())?
            .as_any()
            .downcast_ref::<Events<E>>()
    }

    fn get_storage_mut<E: Event>(&mut self) -> Option<&mut Events<E>> {
        self.storages
            .get_mut(&TypeId::of::<E>())?
            .as_any_mut()
            .downcast_mut::<Events<E>>()
    }
}
