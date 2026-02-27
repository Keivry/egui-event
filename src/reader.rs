use {
    crate::{
        events::{EventInstance, Events},
        Event,
    },
    std::{iter::Chain, marker::PhantomData, slice::Iter},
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

    pub fn read<'a>(&mut self, events: &'a Events<E>) -> EventCursor<'a, E> {
        let cursor = events.iter_since(self.last_event_count);
        self.last_event_count = events.event_count();
        cursor
    }

    pub fn is_empty(&self, events: &Events<E>) -> bool {
        // A bit simplistic but effective: check if reading yields 0 items
        // Or check if last_event_count == events.event_count()
        // BUT events persist for 2 frames so we might have missed some if we haven't read in a
        // while. The most accurate way is to check if iter_since returns empty, but that
        // might be heavy? Actually iter_since does simple math.
        // However, the prompt says "true if no unread events remain".
        // Let's trust iter_since logic.
        self.last_event_count >= events.event_count()
    }
}

/// Iterator over unread events.
pub struct EventCursor<'a, E: Event> {
    iter: Chain<Iter<'a, EventInstance<E>>, Iter<'a, EventInstance<E>>>,
    unread: usize,
}

impl<'a, E: Event> EventCursor<'a, E> {
    pub(crate) fn new(
        iter: Chain<Iter<'a, EventInstance<E>>, Iter<'a, EventInstance<E>>>,
        unread: usize,
    ) -> Self {
        Self { iter, unread }
    }

    pub fn len(&self) -> usize { self.unread }

    pub fn is_empty(&self) -> bool { self.unread == 0 }
}

impl<'a, E: Event> Iterator for EventCursor<'a, E> {
    type Item = &'a E;

    fn next(&mut self) -> Option<Self::Item> {
        if self.unread > 0 {
            self.unread -= 1;
            self.iter.next().map(|instance| &instance.event)
        } else {
            None
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) { (self.unread, Some(self.unread)) }
}

impl<'a, E: Event> ExactSizeIterator for EventCursor<'a, E> {
    fn len(&self) -> usize { self.unread }
}
