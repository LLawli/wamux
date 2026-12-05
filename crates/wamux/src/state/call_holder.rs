//! Who holds an answered call's media stream (#304), and until when the call
//! waits for a holder. One holder at a time. Every hand-off to the holder is a
//! `try_send`: a stream that does not keep up loses frames and never stalls the
//! call.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::error::WamuxError;
use crate::proto::v1 as pb;
use crate::proto::v1::call_media_response::Part;

/// One item of a holder's response stream.
pub type CallMediaItem = Result<pb::CallMediaResponse, WamuxError>;

/// Responses a holder may have queued.
const HOLDER_QUEUE: usize = 64;
/// Slots media leaves free, so a stream behind on frames still gets the call's
/// events and the failures of its own commands.
const EVENT_RESERVE: usize = 32;

/// Why the call let go of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revocation {
    /// A newer stream attached.
    TakenOver,
    /// The call is over and everything pending was queued.
    CallEnded,
}

/// Which of the peer's media a stream asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listening {
    pub audio: bool,
    pub video: bool,
}

/// A stream's side of holding a call.
pub struct Attachment {
    pub id: u64,
    pub outbox: mpsc::Sender<CallMediaItem>,
    pub responses: mpsc::Receiver<CallMediaItem>,
    pub revoked: oneshot::Receiver<Revocation>,
}

struct Holder {
    id: u64,
    outbox: mpsc::Sender<CallMediaItem>,
    listening: Listening,
    revoke: oneshot::Sender<Revocation>,
}

#[derive(Default)]
struct Seat {
    holder: Option<Holder>,
    last_id: u64,
    /// The call is ending: no stream may attach any more.
    sealed: bool,
}

pub(super) struct HolderSeat {
    seat: Mutex<Seat>,
    grace: Duration,
    /// What every stream is told first: a later one has to build its packets
    /// the same way the first did.
    attached: pb::CallAttached,
    /// When the unheld call ends; `None` while held, or while a zero-grace
    /// call still waits for its first stream.
    deadline: watch::Sender<Option<Instant>>,
}

impl HolderSeat {
    /// The grace runs from the answer. A zero grace would end the call before
    /// any stream could arrive, so that first wait has no bound.
    pub(super) fn new(grace: Duration) -> Self {
        let first = (!grace.is_zero()).then(|| Instant::now() + grace);
        Self {
            seat: Mutex::default(),
            grace,
            attached: pb::CallAttached::default(),
            deadline: watch::Sender::new(first),
        }
    }

    /// The seat of a call whose streams are told `attached`.
    pub(super) fn announcing(mut self, attached: pb::CallAttached) -> Self {
        self.attached = attached;
        self
    }

    fn lock(&self) -> MutexGuard<'_, Seat> {
        // Nothing under this lock can panic half way through a change.
        self.seat.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn deadline(&self) -> watch::Receiver<Option<Instant>> {
        self.deadline.subscribe()
    }

    /// Take the call over; `None` once it is ending. `attached` is queued
    /// under the lock, so it precedes anything the call delivers.
    pub(super) fn attach(&self, listening: Listening) -> Option<Attachment> {
        let (outbox, responses) = mpsc::channel(HOLDER_QUEUE);
        let (revoke, revoked) = oneshot::channel();
        let mut seat = self.lock();
        if seat.sealed {
            return None;
        }
        seat.last_id += 1;
        let id = seat.last_id;
        offer_to(&outbox, Part::Attached(self.attached));
        let holder = Holder {
            id,
            outbox: outbox.clone(),
            listening,
            revoke,
        };
        if let Some(older) = seat.holder.replace(holder) {
            // An older stream that already left has nothing to be told.
            let _ = older.revoke.send(Revocation::TakenOver);
        }
        self.deadline.send_replace(None);
        Some(Attachment {
            id,
            outbox,
            responses,
            revoked,
        })
    }

    /// The stream `id` ended. The grace restarts only if it still held the
    /// call: a stream that was taken over ends without effect.
    pub(super) fn release(&self, id: u64) {
        let mut seat = self.lock();
        if seat.sealed || seat.holder.as_ref().is_none_or(|holder| holder.id != id) {
            return;
        }
        seat.holder = None;
        self.deadline
            .send_replace(Some(Instant::now() + self.grace));
    }

    /// Seal the call if its grace ran out with nobody holding it. Decided
    /// under the lock, so a stream attaching at the deadline either gets the
    /// call or finds it ending.
    pub(super) fn seal_if_expired(&self) -> bool {
        let mut seat = self.lock();
        let due = self
            .deadline
            .borrow()
            .is_some_and(|deadline| deadline <= Instant::now());
        if seat.sealed || seat.holder.is_some() || !due {
            return false;
        }
        seat.sealed = true;
        self.deadline.send_replace(None);
        true
    }

    pub(super) fn seal(&self) {
        let mut seat = self.lock();
        seat.sealed = true;
        self.deadline.send_replace(None);
    }

    /// Let the holder go: its stream ends once it read what is queued.
    pub(super) fn close(&self) {
        let mut seat = self.lock();
        seat.sealed = true;
        if let Some(holder) = seat.holder.take() {
            let _ = holder.revoke.send(Revocation::CallEnded);
        }
    }

    pub(super) fn deliver_audio(&self, frame: impl FnOnce() -> pb::CallAudioFrame) {
        self.deliver_media(|listening| listening.audio, || Part::Audio(frame()));
    }

    pub(super) fn deliver_video(&self, frame: impl FnOnce() -> pb::CallVideoFrame) {
        self.deliver_media(|listening| listening.video, || Part::Video(frame()));
    }

    /// A frame nobody listens to, or that finds the queue at the reserve, is
    /// dropped before it is even mapped.
    fn deliver_media(&self, wanted: impl Fn(Listening) -> bool, part: impl FnOnce() -> Part) {
        let seat = self.lock();
        let Some(holder) = seat.holder.as_ref() else {
            return;
        };
        if wanted(holder.listening) && holder.outbox.capacity() > EVENT_RESERVE {
            offer_to(&holder.outbox, part());
        }
    }

    /// An event of the call. Without a holder it is gone: nothing is kept for
    /// a later stream.
    pub(super) fn deliver_event(&self, event: pb::CallMediaEvent) {
        if let Some(holder) = self.lock().holder.as_ref() {
            offer_to(&holder.outbox, Part::Event(event));
        }
    }
}

/// Queue `part` if there is room; a full or closed stream loses it.
pub fn offer_to(outbox: &mpsc::Sender<CallMediaItem>, part: Part) {
    let _ = outbox.try_send(Ok(pb::CallMediaResponse { part: Some(part) }));
}

#[cfg(test)]
#[path = "call_holder_tests.rs"]
mod tests;
