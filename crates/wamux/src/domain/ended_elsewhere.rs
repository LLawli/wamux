//! A call that was ringing this account and was accepted or rejected on another
//! of its devices (#310). It crosses as the `ended_elsewhere` action of a
//! CallEvent: after it the offer can no longer be answered.

use wacore::types::call::{CallEndedElsewhere, ElsewhereOutcome};
use wamux_types::relay_lib_jid;

use crate::proto::v1 as pb;

pub fn ended_elsewhere_event_of(ended: &CallEndedElsewhere) -> pb::CallEvent {
    let action = pb::CallEndedElsewhere {
        outcome: elsewhere_outcome_of(ended.outcome) as i32,
    };
    pb::CallEvent {
        from: relay_lib_jid(&ended.from),
        call_id: ended.call_id.clone(),
        timestamp: ended.timestamp.as_millis(),
        action: Some(pb::call_event::Action::EndedElsewhere(action)),
        // The library's event carries nothing else of the `<call>` stanza.
        ..pb::CallEvent::default()
    }
}

fn elsewhere_outcome_of(outcome: ElsewhereOutcome) -> pb::ElsewhereOutcome {
    match outcome {
        ElsewhereOutcome::Accepted => pb::ElsewhereOutcome::Accepted,
        ElsewhereOutcome::Rejected => pb::ElsewhereOutcome::Rejected,
        // `ElsewhereOutcome` is non_exhaustive: the compiler demands this arm,
        // and an outcome the library adds later must cross as UNKNOWN, never
        // UNSPECIFIED, which would read as a field nobody filled.
        _ => pb::ElsewhereOutcome::Unknown,
    }
}

#[cfg(test)]
#[path = "ended_elsewhere_tests.rs"]
mod tests;
