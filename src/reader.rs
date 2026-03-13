// SPDX-License-Identifier: MIT OR Apache-2.0

use {
    crate::{
        Event,
        events::{EventInstance, Events},
    },
    std::{
        fmt,
        iter::{Chain, FusedIterator},
        marker::PhantomData,
        slice::Iter,
    },
};

/// Cursor-based reader. Tracks position so multiple readers can independently consume events.
#[derive(Debug)]
pub struct EventReader<E: Event> {
    pub(crate) last_event_count: usize,
    _marker: PhantomData<E>,
}

impl<E: Event> Default for EventReader<E> {
    fn default() -> Self { Self::new() }
}

impl<E: Event> EventReader<E> {
    pub fn new() -> Self {
        Self {
            last_event_count: 0,
            _marker: PhantomData,
        }
    }

    /// Creates a reader whose cursor starts at `last_event_count`.
    ///
    /// Used internally by [`Dispatcher`](crate::Dispatcher) to initialize a
    /// newly-registered handler at the start of the current frame, skipping
    /// any stale events from earlier frames.
    pub(crate) fn with_start(last_event_count: usize) -> Self {
        Self {
            last_event_count,
            _marker: PhantomData,
        }
    }

    /// Returns an iterator over all unread events.
    ///
    /// The reader's cursor advances **lazily** — only as you consume items from
    /// the returned [`EventCursor`]. Events you don't iterate remain unread and
    /// will be returned again on the next call to `read()`.
    pub fn read<'a>(&'a mut self, events: &'a Events<E>) -> EventCursor<'a, E> {
        events.iter_from_tracked(self.last_event_count, &mut self.last_event_count)
    }

    /// Returns `true` if there are no unread events.
    pub fn is_empty(&self, events: &Events<E>) -> bool {
        events.iter_from(self.last_event_count).is_empty()
    }
}

/// Iterator over unread events.
///
/// Advances the owning [`EventReader`]'s cursor lazily — only events actually
/// yielded by `next()` are marked as consumed.
///
/// The cursor update is written back to the reader **once, on drop**, rather
/// than on every iteration. This allows the compiler to vectorize tight event
/// loops and avoids repeated writes through the tracker pointer.
pub struct EventCursor<'a, E: Event> {
    iter: Chain<Iter<'a, EventInstance<E>>, Iter<'a, EventInstance<E>>>,
    unread: usize,
    /// Optional back-pointer into the owning reader's `last_event_count`.
    /// `None` for non-tracking iterators (e.g. from `Events::iter_since`).
    tracker: Option<&'a mut usize>,
    /// The `event_count` of the most recently yielded event instance.
    /// `None` if no events have been yielded yet (tracker left untouched on drop).
    last_event_count: Option<usize>,
}

impl<'a, E: Event> EventCursor<'a, E> {
    pub(crate) fn new(
        iter: Chain<Iter<'a, EventInstance<E>>, Iter<'a, EventInstance<E>>>,
        unread: usize,
        tracker: Option<&'a mut usize>,
    ) -> Self {
        Self {
            iter,
            unread,
            tracker,
            last_event_count: None,
        }
    }

    pub fn is_empty(&self) -> bool { self.unread == 0 }
}

impl<'a, E: Event> fmt::Debug for EventCursor<'a, E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventCursor")
            .field("unread", &self.unread)
            .finish_non_exhaustive()
    }
}

impl<'a, E: Event> Iterator for EventCursor<'a, E> {
    type Item = &'a E;

    fn next(&mut self) -> Option<Self::Item> {
        if self.unread > 0 {
            self.unread -= 1;
            self.iter.next().map(|instance| {
                // Record the last seen event count; the tracker is written once
                // in Drop rather than on every call to avoid aliased pointer
                // writes that prevent auto-vectorization.
                self.last_event_count = Some(instance.event_count);
                &instance.event
            })
        } else {
            None
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) { (self.unread, Some(self.unread)) }
}

impl<'a, E: Event> ExactSizeIterator for EventCursor<'a, E> {
    fn len(&self) -> usize { self.unread }
}

impl<'a, E: Event> FusedIterator for EventCursor<'a, E> {}

/// Write the cursor position back to the owning reader exactly once on drop.
///
/// If no events were yielded (e.g. the cursor was never iterated, or was
/// created on an empty event set), the tracker is left unchanged so that the
/// reader's position is preserved for the next `read()` call.
///
/// If the thread is currently panicking (stack unwind), the cursor is **not**
/// advanced. This preserves at-least-once delivery semantics on panic: the
/// partially-consumed events remain readable after the panic is caught, rather
/// than being silently skipped because the cursor was prematurely advanced
/// during unwind.
///
/// **Limitation**: the guard uses [`std::thread::panicking`], which is
/// thread-scoped, not closure-scoped. If an `EventCursor` is created and
/// dropped inside a [`std::panic::catch_unwind`] handler that itself runs
/// while the thread is already unwinding (nested `catch_unwind`), the guard
/// will also skip the write-back for that inner cursor, even though the inner
/// panic was caught. In practice this only matters when `catch_unwind` is
/// nested inside an event handler.
impl<'a, E: Event> Drop for EventCursor<'a, E> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        if let (Some(t), Some(count)) = (&mut self.tracker, self.last_event_count) {
            **t = count + 1;
        }
    }
}
