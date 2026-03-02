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
    pub fn new() -> Self {
        Self {
            events_a: EventSequence::default(),
            events_b: EventSequence::default(),
            event_count: 0,
            write_to_b: false,
        }
    }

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

    pub fn clear(&mut self) {
        self.events_a.events.clear();
        self.events_a.start_event_count = self.event_count;
        self.events_b.events.clear();
        self.events_b.start_event_count = self.event_count;
    }

    pub fn len(&self) -> usize { self.events_a.events.len() + self.events_b.events.len() }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub fn event_count(&self) -> usize { self.event_count }

    /// Returns the `event_count` at the start of the current write buffer.
    ///
    /// Equivalent to the global event count at the time of the most recent
    /// [`update`](Self::update) call (or 0 if `update` has never been called).
    ///
    /// Used by [`Dispatcher`](crate::Dispatcher) to initialize a newly-registered
    /// handler's cursor. A handler initialized here will see **all events from the
    /// current frame**, including events sent before the handler was registered in
    /// the same frame. Only events from prior frames are skipped.
    pub fn frame_start_event_count(&self) -> usize {
        let (_, current) = self.buffers();
        current.start_event_count
    }

    fn buffers(&self) -> (&EventSequence<E>, &EventSequence<E>) {
        if self.write_to_b {
            (&self.events_a, &self.events_b)
        } else {
            (&self.events_b, &self.events_a)
        }
    }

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

    // Delegates to `Events<E>::update()` on the concrete type.
    fn update(&mut self) { self.update(); }

    // Delegates to `Events<E>::clear()` on the concrete type.
    fn clear(&mut self) { self.clear(); }
}
