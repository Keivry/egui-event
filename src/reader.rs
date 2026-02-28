use {
    crate::{
        events::{EventInstance, Events},
        Event,
    },
    std::{iter::{Chain, FusedIterator}, marker::PhantomData, slice::Iter},
};

/// Cursor-based reader. Tracks position so multiple readers can independently consume events.
#[derive(Debug)]
pub struct EventReader<E: Event> {
    last_event_count: usize,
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

    /// Returns an iterator over all unread events.
    ///
    /// The reader's cursor advances **lazily** — only as you consume items from
    /// the returned [`EventCursor`]. Events you don't iterate remain unread and
    /// will be returned again on the next call to `read()`.
    pub fn read<'a>(&'a mut self, events: &'a Events<E>) -> EventCursor<'a, E> {
        events.iter_since_tracked(self.last_event_count, &mut self.last_event_count)
    }

    /// Returns `true` if there are no unread events.
    pub fn is_empty(&self, events: &Events<E>) -> bool {
        events.iter_since(self.last_event_count).is_empty()
    }
}

/// Iterator over unread events.
///
/// Advances the owning [`EventReader`]'s cursor lazily — only events actually
/// yielded by `next()` are marked as consumed.
pub struct EventCursor<'a, E: Event> {
    iter: Chain<Iter<'a, EventInstance<E>>, Iter<'a, EventInstance<E>>>,
    unread: usize,
    /// Optional back-pointer into the owning reader's `last_event_count`.
    /// `None` for non-tracking iterators (e.g. from `Events::iter_since`).
    tracker: Option<&'a mut usize>,
}

impl<'a, E: Event> EventCursor<'a, E> {
    pub(crate) fn new(
        iter: Chain<Iter<'a, EventInstance<E>>, Iter<'a, EventInstance<E>>>,
        unread: usize,
        tracker: Option<&'a mut usize>,
    ) -> Self {
        Self { iter, unread, tracker }
    }

    pub fn len(&self) -> usize { self.unread }

    pub fn is_empty(&self) -> bool { self.unread == 0 }
}

impl<'a, E: Event> Iterator for EventCursor<'a, E> {
    type Item = &'a E;

    fn next(&mut self) -> Option<Self::Item> {
        if self.unread > 0 {
            self.unread -= 1;
            self.iter.next().map(|instance| {
                // Advance the reader's cursor past this event (lazy).
                if let Some(t) = &mut self.tracker {
                    **t = instance.event_count + 1;
                }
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
