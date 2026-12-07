//! One account's calls (#304): the offers ringing now and the calls answered.
//! In memory only; a restart or a disconnect forgets them, as the library does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use wacore::types::call::{CallAction, IncomingCall};
use wacore::types::events::Event;
use wamux_types::Jid;
use whatsapp_rust::Client;

use super::call_pump::CallPump;
use super::live_call::{LiveCallSession, no_such_call, open_ports};
use super::ringing_offers::RingingOffers;
use crate::domain::call_engine::CallEngine;
use crate::error::WamuxError;

/// What answering a ringing offer takes.
pub struct AnswerRequest {
    pub call_id: String,
    pub call_creator: Jid,
    pub video: bool,
    /// How long the answered call is kept with no stream holding it.
    pub grace: Duration,
}

#[derive(Default)]
struct CallBook {
    ringing: RingingOffers,
    answered: HashMap<String, Arc<LiveCallSession>>,
    /// Bumped by `end_all`, so an answer still in flight then cannot leave a
    /// call behind on a stopped account.
    stops: u64,
}

/// Owned by the `AccountHandle`; fed inline from the publisher, so an offer is
/// answerable by the time any subscriber reads its `CallEvent`.
#[derive(Default)]
pub struct AccountCalls {
    book: Mutex<CallBook>,
}

impl AccountCalls {
    fn book(&self) -> MutexGuard<'_, CallBook> {
        // Every change under this lock is a single map or queue operation.
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep or drop ringing offers according to one library event. Runs on the
    /// library's dispatch path: synchronous and cheap. Answered calls are not
    /// touched here: the library ends their media, and each pump notices.
    pub fn observe(&self, event: &Event) {
        match event {
            Event::IncomingCall(call) => self.observe_signal(call),
            Event::MissedCall(missed) => self.forget_offer(&missed.call_id),
            Event::CallEndedElsewhere(ended) => self.forget_offer(&ended.call_id),
            Event::Disconnected(_) | Event::LoggedOut(_) => self.book().ringing.clear(),
            _ => {}
        }
    }

    fn observe_signal(&self, call: &IncomingCall) {
        match call.action {
            CallAction::Terminate { .. } => self.forget_offer(call.action.call_id()),
            _ => self.book().ringing.retain_offer(call),
        }
    }

    /// The offer of `call_id` can no longer be answered.
    pub fn forget_offer(&self, call_id: &str) {
        self.book().ringing.forget(call_id);
    }

    /// Answer a ringing offer. The offer is gone once the engine has it,
    /// whatever the engine then reports: the library tears a failed answer down.
    pub async fn answer(
        self: &Arc<Self>,
        engine: &dyn CallEngine,
        client: Arc<Client>,
        request: AnswerRequest,
    ) -> Result<(), WamuxError> {
        let (offer, stops) = self.claim_offer(&request)?;
        let (engine_ports, kept, peer) = open_ports(request.video);
        let call = engine.answer(client, &offer, engine_ports).await?;
        let session = LiveCallSession::new(request.call_id, call, kept, request.grace);
        let session = Arc::new(session);
        let replaced = match self.keep_call(session.clone(), stops) {
            Ok(replaced) => replaced,
            Err(stopped) => {
                session.hang_up().await;
                return Err(stopped);
            }
        };
        let pump = CallPump {
            calls: self.clone(),
            session,
        };
        tokio::spawn(pump.run(peer));
        if let Some(replaced) = replaced {
            replaced.hang_up().await;
        }
        Ok(())
    }

    /// The offer to answer, with the stop count it was taken under.
    fn claim_offer(&self, request: &AnswerRequest) -> Result<(IncomingCall, u64), WamuxError> {
        let mut book = self.book();
        let offer = book
            .ringing
            .claim(&request.call_id, &request.call_creator, request.video)?;
        Ok((offer, book.stops))
    }

    /// Keep an answered call, returning an older one of the same id.
    fn keep_call(
        &self,
        session: Arc<LiveCallSession>,
        stops: u64,
    ) -> Result<Option<Arc<LiveCallSession>>, WamuxError> {
        let mut book = self.book();
        if book.stops != stops {
            return Err(WamuxError::NotConnected);
        }
        let call_id = session.call_id().to_string();
        Ok(book.answered.insert(call_id, session))
    }

    pub fn answered_call(&self, call_id: &str) -> Result<Arc<LiveCallSession>, WamuxError> {
        self.book()
            .answered
            .get(call_id)
            .cloned()
            .ok_or_else(|| no_such_call(call_id))
    }

    /// Drop `session`, unless a newer call took its id.
    pub(super) fn forget_call(&self, session: &Arc<LiveCallSession>) {
        let mut book = self.book();
        let current = book
            .answered
            .get(session.call_id())
            .is_some_and(|kept| Arc::ptr_eq(kept, session));
        if current {
            book.answered.remove(session.call_id());
        }
    }

    /// Hang up an answered call.
    pub async fn end_call(&self, call_id: &str) -> Result<(), WamuxError> {
        let removed = self.book().answered.remove(call_id);
        let session = removed.ok_or_else(|| no_such_call(call_id))?;
        session.hang_up().await;
        Ok(())
    }

    /// Hang up every call and forget every offer, before the account's client
    /// goes: afterwards the peer could no longer be told. Waits at most
    /// `within`; a hang-up cut short still tears its call down locally.
    pub async fn end_all(&self, within: Duration) {
        let sessions: Vec<Arc<LiveCallSession>> = {
            let mut book = self.book();
            book.stops += 1;
            book.ringing.clear();
            book.answered.drain().map(|(_, session)| session).collect()
        };
        let hang_ups = futures::future::join_all(sessions.iter().map(|session| session.hang_up()));
        if tokio::time::timeout(within, hang_ups).await.is_err() {
            tracing::warn!(
                calls = sessions.len(),
                "hanging up timed out; stopping anyway"
            );
        }
    }
}
