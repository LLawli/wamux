//! The offers ringing one account (#304). The library hands an offer out once,
//! inside the event, and answering needs that exact value (its media block and
//! ringing generation), so the core keeps it until the call is gone.

use std::collections::VecDeque;

use wacore::types::call::{CallAction, IncomingCall};
use wamux_types::Jid;

use crate::error::WamuxError;

/// A memory guard, not a lifetime: an offer leaves when its call does, and
/// this bounds the account that never hears how one ended. The oldest goes.
const MAX_RINGING_OFFERS: usize = 32;

#[derive(Default)]
pub(super) struct RingingOffers {
    offers: VecDeque<IncomingCall>,
}

impl RingingOffers {
    /// Keep `call` if it is an offer that can still be answered. One replayed
    /// from the offline queue is long dead. A newer offer of the same call
    /// replaces the older one.
    pub(super) fn retain_offer(&mut self, call: &IncomingCall) {
        if !matches!(call.action, CallAction::Offer { .. }) || call.offline {
            return;
        }
        self.forget(call.action.call_id());
        if self.offers.len() == MAX_RINGING_OFFERS {
            self.offers.pop_front();
        }
        self.offers.push_back(call.clone());
    }

    pub(super) fn forget(&mut self, call_id: &str) {
        self.offers.retain(|call| call.action.call_id() != call_id);
    }

    pub(super) fn clear(&mut self) {
        self.offers.clear();
    }

    /// Take the offer to answer it. A refusal leaves it ringing.
    pub(super) fn claim(
        &mut self,
        call_id: &str,
        call_creator: &Jid,
        video: bool,
    ) -> Result<IncomingCall, WamuxError> {
        let unknown = || WamuxError::NotFound(format!("no ringing offer for call '{call_id}'"));
        let at = self
            .offers
            .iter()
            .position(|call| {
                call.action.call_id() == call_id
                    && call.action.call_creator() == call_creator.as_lib()
            })
            .ok_or_else(unknown)?;
        if video && !offers_video(&self.offers[at]) {
            return Err(WamuxError::FailedPrecondition(format!(
                "the offer of call '{call_id}' is audio only: answer without video"
            )));
        }
        self.offers.remove(at).ok_or_else(unknown)
    }
}

fn offers_video(call: &IncomingCall) -> bool {
    matches!(call.action, CallAction::Offer { is_video: true, .. })
}

#[cfg(test)]
#[path = "ringing_offers_tests.rs"]
mod tests;
