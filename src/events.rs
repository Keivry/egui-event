// SPDX-License-Identifier: MIT OR Apache-2.0

use {crate::Event, std::any::Any};

/// Wrapper storing the event and its monotonic index.
#[derive(Debug)]
pub(crate) struct EventInstance<E: Event> {
    pub(crate) event: E,
    pub(crate) event_count: usize,
}

/// One half of the double buffer.
#[derive(Debug)]
struct EventSequence<E: Event> {
    events: Vec<EventInstance<E>>,
    start_event_count: usize,
}

impl<E: Event> Default for EventSequence<E> {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            start_event_count: 0,
        }
    }
}

/// Double-buffered typed event storage. Events persist for 2 update cycles.
///
/// Events sent in cycle N are readable in cycles N and N+1. After two calls to
/// [`update`](Self::update) without being read, events are **permanently
/// discarded** — readers that fall more than one cycle behind will silently
/// miss those events. Design your frame loop so that every active
/// [`EventReader`](crate::EventReader) calls `read()` at least once per cycle.
#[derive(Debug)]
pub struct Events<E: Event> {
    events_a: EventSequence<E>,
    events_b: EventSequence<E>,
    event_count: usize, // monotonically increasing total
    write_to_b: bool,   // true when buffer B is the current write target
}

impl<E: Event> Default for Events<E> {
    fn default() -> Self { Self::new() }
}

impl<E: Event> Events<E> {
    /// Creates a new, empty double-buffered event storage.
    pub fn new() -> Self {
        Self {
            events_a: EventSequence::default(),
            events_b: EventSequence::default(),
            event_count: 0,
            write_to_b: false,
        }
    }

    /// Appends `event` to the current write buffer.
    ///
    /// The event is assigned a monotonically increasing `event_count` index and
    /// becomes readable by [`EventReader`](crate::EventReader)s in this and the
    /// next update cycle.
    pub fn send(&mut self, event: E) {
        let event_instance = EventInstance {
            event,
            event_count: self.event_count,
        };

        let sequence = if self.write_to_b {
            &mut self.events_b
        } else {
            &mut self.events_a
        };

        sequence.events.push(event_instance);
        self.event_count += 1;
    }

    /// Rotates the double buffer: clears the stale buffer and makes the current
    /// write buffer the new read buffer.
    ///
    /// Call this **once per frame** (typically via
    /// [`EventRegistry::update`](crate::EventRegistry::update)). Events sent before this call
    /// remain readable for one more cycle; after two consecutive `update()` calls without being
    /// read, they are permanently lost.
    pub fn update(&mut self) {
        let old = if self.write_to_b {
            &mut self.events_a
        } else {
            &mut self.events_b
        };

        // Clear the old buffer (which becomes the new current)
        old.events.clear();
        old.start_event_count = self.event_count;

        // Swap
        self.write_to_b = !self.write_to_b;

        #[cfg(debug_assertions)]
        {
            let (stale, cur) = self.buffers();
            debug_assert_eq!(
                stale.start_event_count + stale.events.len(),
                cur.start_event_count,
                "event buffer start counts are not contiguous after update()"
            );
        }
    }

    /// Discards all events in both buffers immediately.
    ///
    /// Resets internal cursors so that readers started after `clear()` will not
    /// see any previously sent events. Prefer calling [`update`](Self::update)
    /// per frame unless you explicitly need to drop all pending events now.
    pub fn clear(&mut self) {
        self.events_a.events.clear();
        self.events_a.start_event_count = self.event_count;
        self.events_b.events.clear();
        self.events_b.start_event_count = self.event_count;
    }

    /// Total number of events currently held across both buffers.
    pub fn len(&self) -> usize { self.events_a.events.len() + self.events_b.events.len() }

    /// Returns `true` if both buffers are empty.
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    /// Monotonically increasing count of all events ever sent to this storage.
    ///
    /// Used by [`EventReader`](crate::EventReader) cursors to track their read position.
    /// Never resets, even after [`clear`](Self::clear) or [`update`](Self::update).
    pub fn event_count(&self) -> usize { self.event_count }

    fn buffers(&self) -> (&EventSequence<E>, &EventSequence<E>) {
        if self.write_to_b {
            (&self.events_a, &self.events_b)
        } else {
            (&self.events_b, &self.events_a)
        }
    }

    /// Returns a non-tracking iterator starting from `last_event_count`.
    ///
    /// Unlike [`EventReader::read`], calling this method **does not advance any
    /// reader cursor** — the same events will be yielded again on the next call
    /// with the same `last_event_count`. Use this when you want a snapshot view
    /// without side-effects (e.g. for `is_empty` checks or one-off inspections).
    ///
    /// Events older than 2 [`update`](Self::update) cycles are no longer
    /// accessible regardless of the value of `last_event_count`.
    pub fn iter_from(&self, last_event_count: usize) -> crate::reader::EventCursor<'_, E> {
        self.iter_from_impl(last_event_count, None)
    }

    /// Like [`iter_from`](Self::iter_from), but writes the cursor back into `tracker` as events
    /// are yielded. Used by [`EventReader::read`] for lazy cursor advancement.
    pub(crate) fn iter_from_tracked<'a>(
        &'a self,
        last_event_count: usize,
        tracker: &'a mut usize,
    ) -> crate::reader::EventCursor<'a, E> {
        self.iter_from_impl(last_event_count, Some(tracker))
    }

    fn iter_from_impl<'a>(
        &'a self,
        last_event_count: usize,
        tracker: Option<&'a mut usize>,
    ) -> crate::reader::EventCursor<'a, E> {
        let (old, current) = self.buffers();

        let old_skip = last_event_count.saturating_sub(old.start_event_count);
        let current_skip = last_event_count.saturating_sub(current.start_event_count);

        let old_start = old_skip.min(old.events.len());
        let current_start = current_skip.min(current.events.len());

        let old_remaining = &old.events[old_start..];
        let current_remaining = &current.events[current_start..];

        let unread = old_remaining.len() + current_remaining.len();

        crate::reader::EventCursor::new(
            old_remaining.iter().chain(current_remaining.iter()),
            unread,
            tracker,
        )
    }
}

pub(crate) trait AnyEvents: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn update(&mut self);
    fn clear(&mut self);
}

impl<E: Event> AnyEvents for Events<E> {
    // Delegates to the concrete `Self` via `dyn Any` — required for type erasure.
    fn as_any(&self) -> &dyn Any { self }

    // Delegates to the concrete `Self` via `dyn Any` — required for type erasure.
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    // Delegates to `Events<E>::update()` on the concrete type via UFCS to
    // avoid recursing into `AnyEvents::update` (which has the same name).
    fn update(&mut self) { Events::<E>::update(self); }

    // Delegates to `Events<E>::clear()` on the concrete type via UFCS to
    // avoid recursing into `AnyEvents::clear` (which has the same name).
    fn clear(&mut self) { Events::<E>::clear(self); }
}
