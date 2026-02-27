//! Internal queue that holds pending input events and output productions.
//!
//! [`EventQueue`] is shared by both [`crate::Dispatcher`] and
//! [`crate::AppDispatcher`] to eliminate duplicated `pending` /
//! `productions` management code.  It is intentionally `pub(crate)` — the
//! public surface lives on the dispatcher types.

use {crate::Event, std::collections::VecDeque};

// ── EventQueue ────────────────────────────────────────────────────────────────

/// Encapsulates the pending-input and production-output queues that every
/// dispatcher variant needs.
///
/// * **pending** — events waiting to be processed by the next `run()` call.
/// * **productions** — events emitted by pipeline stages as outputs.
pub(crate) struct EventQueue {
    pub(crate) pending: VecDeque<Box<dyn Event>>,
    pub(crate) productions: Vec<Box<dyn Event>>,
}

impl EventQueue {
    /// Create an empty queue with a capacity hint for the pending deque.
    #[must_use]
    pub(crate) fn new(pending_capacity: usize) -> Self {
        Self {
            pending: VecDeque::with_capacity(pending_capacity),
            productions: Vec::new(),
        }
    }

    // ── Pending input ─────────────────────────────────────────────────────

    /// Push one event onto the back of the pending queue.
    #[inline]
    pub(crate) fn push(&mut self, event: Box<dyn Event>) { self.pending.push_back(event); }

    /// Push multiple events onto the pending queue.
    #[inline]
    pub(crate) fn push_many(&mut self, events: impl IntoIterator<Item = Box<dyn Event>>) {
        self.pending.extend(events);
    }

    /// Push `event` only if the pending queue has fewer than `max` events.
    ///
    /// Returns `Err(event)` when at or above capacity.
    #[inline]
    pub(crate) fn try_push(
        &mut self,
        event: Box<dyn Event>,
        max: usize,
    ) -> Result<(), Box<dyn Event>> {
        if self.pending.len() >= max {
            Err(event)
        } else {
            self.pending.push_back(event);
            Ok(())
        }
    }

    /// Pop the front-most pending event.
    #[inline]
    pub(crate) fn pop_front(&mut self) -> Option<Box<dyn Event>> { self.pending.pop_front() }

    /// Number of events currently in the pending queue.
    #[inline]
    pub(crate) fn pending_count(&self) -> usize { self.pending.len() }

    /// Clear all pending events without processing them.
    #[inline]
    pub(crate) fn clear_pending(&mut self) { self.pending.clear(); }

    /// Reserve capacity for at least `additional` more pending events.
    #[inline]
    pub(crate) fn reserve_pending(&mut self, additional: usize) {
        self.pending.reserve(additional);
    }

    /// Iterate over pending events by reference (front-to-back order).
    pub(crate) fn pending_iter(&self) -> impl Iterator<Item = &dyn Event> {
        self.pending.iter().map(|b| b.as_ref())
    }

    // ── Productions output ────────────────────────────────────────────────

    /// Append a production event to the output buffer.
    #[inline]
    pub(crate) fn push_production(&mut self, event: Box<dyn Event>) {
        self.productions.push(event);
    }

    /// Take all productions, leaving the buffer empty.
    #[inline]
    pub(crate) fn take_productions(&mut self) -> Vec<Box<dyn Event>> {
        std::mem::take(&mut self.productions)
    }

    /// Clear all productions without consuming them.
    #[inline]
    pub(crate) fn clear_productions(&mut self) { self.productions.clear(); }

    /// Borrow the current productions slice.
    #[inline]
    pub(crate) fn productions(&self) -> &[Box<dyn Event>] { &self.productions }

    /// Drain iterator over productions.
    pub(crate) fn drain_productions(&mut self) -> impl Iterator<Item = Box<dyn Event>> + '_ {
        self.productions.drain(..)
    }

    // ── Maintenance ───────────────────────────────────────────────────────

    /// Shrink both internal buffers to fit their current contents.
    pub(crate) fn shrink_to_fit(&mut self) {
        self.pending.shrink_to_fit();
        self.productions.shrink_to_fit();
    }
}

impl std::fmt::Debug for EventQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventQueue")
            .field("pending", &self.pending.len())
            .field("productions", &self.productions.len())
            .finish()
    }
}
