//! The one task of an answered call (#304): it drains the library's events and
//! the peer's media towards the holding stream, runs the grace, and forgets the
//! call once its media task has finished. It always drains, held or not, so
//! nothing backs up into the library.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use whatsapp_rust::voip::CallEvent;

use super::account_calls::AccountCalls;
use super::live_call::{LiveCallSession, PeerMedia};
use crate::domain::call_media_event::{audio_frame_of, media_event_of, video_frame_of};

/// How long an ended call's event queue may stay quiet before what was pending
/// counts as delivered. The queue itself need not close with the call.
const PENDING_EVENT_QUIET: Duration = Duration::from_millis(200);

pub(super) struct CallPump {
    pub(super) calls: Arc<AccountCalls>,
    pub(super) session: Arc<LiveCallSession>,
}

/// Each source turns `None` once its channel closed, so a closed one is not
/// polled again.
struct Sources {
    events: Option<async_channel::Receiver<CallEvent>>,
    media: PeerMedia,
    audio_open: bool,
    video_open: bool,
}

impl CallPump {
    pub(super) async fn run(self, media: PeerMedia) {
        let mut sources = Sources {
            events: self.session.events(),
            media,
            audio_open: true,
            video_open: true,
        };
        self.relay_until_ended(&mut sources).await;
        self.session.seat.seal();
        self.calls.forget_call(&self.session);
        self.deliver_pending_events(sources.events).await;
        self.session.seat.close();
    }

    async fn relay_until_ended(&self, sources: &mut Sources) {
        let ended = self.session.wait_ended();
        tokio::pin!(ended);
        let mut deadline = self.session.seat.deadline();
        loop {
            let due: Option<Instant> = *deadline.borrow_and_update();
            tokio::select! {
                () = &mut ended => return,
                () = reached(due) => self.end_unheld_call().await,
                // The sender lives in the session this pump holds.
                _ = deadline.changed() => {}
                event = next_event(sources.events.as_ref()) => self.relay_event(event, sources),
                frame = sources.media.audio.recv(), if sources.audio_open => match frame {
                    Ok(frame) => self.session.seat.deliver_audio(|| audio_frame_of(&frame)),
                    Err(_) => sources.audio_open = false,
                },
                frame = sources.media.video.recv(), if sources.video_open => match frame {
                    Ok(frame) => self.session.seat.deliver_video(|| video_frame_of(frame)),
                    Err(_) => sources.video_open = false,
                },
            }
        }
    }

    fn relay_event(&self, event: Option<CallEvent>, sources: &mut Sources) {
        match event {
            Some(event) => self.session.seat.deliver_event(media_event_of(&event)),
            None => sources.events = None,
        }
    }

    /// The grace ran out. A stream that attached in the meantime keeps the
    /// call, and the next turn of the loop reads the new deadline.
    async fn end_unheld_call(&self) {
        if !self.session.seat.seal_if_expired() {
            return;
        }
        tracing::info!(call_id = %self.session.call_id(), "no stream within the grace; ending the call");
        self.calls.forget_call(&self.session);
        self.session.hang_up().await;
    }

    /// What the call said before it ended reaches the holder before its stream
    /// does end. `closed` is the last event of a call.
    async fn deliver_pending_events(&self, events: Option<async_channel::Receiver<CallEvent>>) {
        let Some(events) = events else {
            return;
        };
        while let Ok(Ok(event)) = tokio::time::timeout(PENDING_EVENT_QUIET, events.recv()).await {
            self.session.seat.deliver_event(media_event_of(&event));
            if matches!(event, CallEvent::Closed(_)) {
                return;
            }
        }
    }
}

/// Resolves at `due`; never without one.
async fn reached(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}

/// The next event, `None` once the queue closed; never resolves without one.
async fn next_event(events: Option<&async_channel::Receiver<CallEvent>>) -> Option<CallEvent> {
    match events {
        Some(events) => events.recv().await.ok(),
        None => std::future::pending().await,
    }
}
